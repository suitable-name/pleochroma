//! Backup and restore of a coordinator.
//!
//! The certificate folder (`pki/`: the authority's key, the server certificate, the allowlists of
//! paired devices) and the settings file, in one file sealed with a password the owner types.
//!
//! The file is `PLEOBAK1`, the key-derivation settings, a random salt and nonce, and the sealed
//! archive. The key comes from the password with Argon2id; the archive is sealed with
//! AES-256-GCM, and the header is authenticated too, so a changed header fails like a wrong
//! password. A backup holds the authority's private key: the window offers it only on this
//! computer, never to a remote administrator.

use super::{model::CoordinatorSettings, store};
use aes_gcm::{
    Aes256Gcm, KeyInit,
    aead::{Aead, Nonce, Payload},
};
use archive::{Entry, damaged, decode, encode};
use argon2::{Algorithm, Argon2, Params, Version};
use ring::rand::{SecureRandom, SystemRandom};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

mod archive;

/// The first bytes of every backup file.
const MAGIC: &[u8; 8] = b"PLEOBAK1";

/// Salt length in bytes.
const SALT_LEN: usize = 16;

/// AES-GCM nonce length in bytes.
const NONCE_LEN: usize = 12;

/// Header length: the magic, three `u32` key-derivation settings, the salt and the nonce.
const HEADER_LEN: usize = 8 + 12 + SALT_LEN + NONCE_LEN;

/// The fewest characters a backup password may have.
pub const MIN_PASSWORD_CHARS: usize = 8;

/// The largest single file a backup takes (a certificate or a key is a few kilobytes).
const MAX_FILE_BYTES: u64 = 1 << 20;

/// The most files a backup takes.
const MAX_FILES: usize = 256;

/// The largest backup file there can be: the header, the tag, and the most files of the most
/// bytes with their names and lengths. A bigger file is not a backup and is not read.
///
/// 64 bytes for the header and the tag, 4 for the file count, and for each of 257 files (256 and
/// the settings) its bytes and 150 for its name length, name (at most `pki/` and 128), and size;
/// a test pins the figures to [`HEADER_LEN`] and [`MAX_FILES`].
const MAX_BACKUP_BYTES: u64 = 64 + 4 + 257 * (MAX_FILE_BYTES + 150);

/// The name of the settings file inside the archive.
const SETTINGS_ENTRY: &str = "coordinator.toml";

/// The prefix of a certificate-folder file inside the archive.
const PKI_PREFIX: &str = "pki/";

/// The Argon2id cost of a backup: memory in KiB, passes, lanes. The file stores the values it
/// was made with, so they can be raised later without breaking old backups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Kdf {
    /// Memory in KiB.
    memory_kib: u32,
    /// Passes over the memory.
    passes: u32,
    /// Parallel lanes.
    lanes: u32,
}

impl Kdf {
    /// What a real backup uses: 64 MiB, 3 passes, one lane (well over the OWASP minimum).
    const STRONG: Self = Self {
        memory_kib: 65_536,
        passes: 3,
        lanes: 1,
    };

    /// The most memory a backup file may ask for: four times [`Self::STRONG`] (256 MiB). More is
    /// a damaged or hostile header: Argon2 would allocate it up front, and on a small computer
    /// that is an allocation failure of the whole process, which is also the running `serve`.
    const MAX_MEMORY_KIB: u32 = Self::STRONG.memory_kib * 4;

    /// The most passes a backup file may ask for: four times [`Self::STRONG`].
    const MAX_PASSES: u32 = Self::STRONG.passes * 4;

    /// Refuses costs a damaged or hostile file could use to exhaust memory or time.
    fn check(self) -> Result<Self, String> {
        let ok = (8..=Self::MAX_MEMORY_KIB).contains(&self.memory_kib)
            && (1..=Self::MAX_PASSES).contains(&self.passes)
            && (1..=16).contains(&self.lanes);
        if ok {
            Ok(self)
        } else {
            Err("This backup file is damaged.".to_owned())
        }
    }
}

/// Writes a backup of this coordinator (the live settings file and the certificate folder of
/// the data folder in use) to `out`, sealed with `password`.
///
/// # Errors
///
/// A message in plain words: no settings loaded, no certificates to save, a short password, or
/// a file that cannot be read or written.
pub fn export_backup(out: &Path, password: &str) -> Result<(), String> {
    let (settings_file, data_dir) = live_paths()?;
    export_with(&settings_file, &data_dir, out, password, Kdf::STRONG)
}

/// Restores the backup at `file` into this coordinator's data folder and settings file, and
/// makes the restored settings the live ones.
///
/// The certificates go to the data folder in use on this computer, and the restored settings
/// keep naming that same folder (the backup's own data folder is the other computer's and is
/// dropped), so the certificates are where the settings say. The settings are written and made
/// live as one change under the settings store's writer lock ([`store::replace`]). The
/// certificate folder and the settings file that were there are kept next to their place as
/// `*.before-restore-<stamp>`.
///
/// The coordinator must not run while this does: the caller stops it first and starts it again
/// afterwards, so it comes up on the restored certificates and settings.
///
/// # Errors
///
/// A message in plain words: a wrong password or a file that is not a backup (nothing is
/// changed), or a file that cannot be written.
///
/// On success, the folder the previous certificates were set aside in (`None` when there were
/// none). It holds the previous private keys and stays until the owner deletes it; the restore
/// deletes nothing by itself, so the window names the folder to the owner.
pub fn import_backup(file: &Path, password: &str) -> Result<Option<PathBuf>, String> {
    let (settings_file, data_dir) = live_paths()?;
    let data_folder = store::with_current(|live| live.data_folder.clone());
    import_with(
        file,
        &settings_file,
        &data_dir,
        data_folder,
        password,
        &store::replace,
    )
}

/// The settings file and the data folder of the live coordinator.
fn live_paths() -> Result<(PathBuf, PathBuf), String> {
    let settings_file = store::settings_file().ok_or("The settings are not loaded yet.")?;
    let data_dir = store::data_dir().ok_or("The settings are not loaded yet.")?;
    Ok((settings_file, data_dir))
}

/// [`export_backup`] for explicit places and cost.
fn export_with(
    settings_file: &Path,
    data_dir: &Path,
    out: &Path,
    password: &str,
    kdf: Kdf,
) -> Result<(), String> {
    export_through(
        settings_file,
        data_dir,
        out,
        password,
        kdf,
        std::io::Write::write_all,
    )
}

/// The export owns the atomic replacement. Only the step that fills its temporary
/// file is injectable, so tests can fail that step after writing a partial backup.
fn export_through(
    settings_file: &Path,
    data_dir: &Path,
    out: &Path,
    password: &str,
    kdf: Kdf,
    fill: impl FnOnce(&mut std::fs::File, &[u8]) -> std::io::Result<()>,
) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(format!(
            "The password needs at least {MIN_PASSWORD_CHARS} characters."
        ));
    }
    let entries = collect(settings_file, data_dir)?;
    let archive = encode(&entries)?;
    let sealed = seal(&archive, password, kdf)?;
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create the folder for the backup: {e}"))?;
    }
    crate::blocks::atomic_write::write_atomic_with(out, |file| fill(file, &sealed))
        .map_err(|e| format!("Could not write the backup: {e}"))
}

/// [`import_backup`] for explicit places. `data_folder` is the data folder this computer's
/// settings choose (`None` for the default one); the restored settings get it in place of the
/// backup's. `write` puts the restored settings in place (the live store, or a file in a test).
fn import_with(
    file: &Path,
    settings_file: &Path,
    data_dir: &Path,
    data_folder: Option<PathBuf>,
    password: &str,
    write: &dyn Fn(CoordinatorSettings) -> Result<(), String>,
) -> Result<Option<PathBuf>, String> {
    let blob = read_backup_file(file)?;
    let archive = Zeroizing::new(open(&blob, password)?);
    let entries = decode(&archive)?;
    if !entries
        .iter()
        .any(|e| e.name == format!("{PKI_PREFIX}{}", crate::pki::CA_CERT_FILE))
    {
        return Err("This backup holds no certificates, so it cannot be restored.".to_owned());
    }
    let settings = if let Some(entry) = entries.iter().find(|e| e.name == SETTINGS_ENTRY) {
        let text = std::str::from_utf8(&entry.data)
            .map_err(|_| "This backup file is damaged.".to_owned())?;
        let mut settings: CoordinatorSettings =
            toml::from_str(text).map_err(|_| "This backup file is damaged.".to_owned())?;
        settings.validate()?;
        // The restored certificates land in this computer's data folder, so the settings name
        // that one and not the folder of the computer the backup came from.
        settings.data_folder = data_folder;
        Some(settings)
    } else {
        None
    };

    let stamp = super::utc_stamp();
    let aside = swap_in_certificates(data_dir, &entries, &stamp)?;
    if let Some(settings) = settings {
        let kept_note = aside.as_ref().map_or_else(String::new, |aside| {
            format!(" The previous certificates are in {}.", aside.display())
        });
        if settings_file.exists() {
            let mut aside = settings_file.file_name().unwrap_or_default().to_os_string();
            aside.push(format!(".before-restore-{stamp}"));
            std::fs::copy(settings_file, settings_file.with_file_name(aside)).map_err(|e| {
                format!(
                    "The certificates were restored, but the current settings could not be kept: {e}.{kept_note}"
                )
            })?;
        }
        write(settings).map_err(|e| {
            format!("The certificates were restored, but the settings could not be written: {e}{kept_note}")
        })?;
    }
    Ok(aside)
}

/// What a file that is no backup answers.
const NOT_A_BACKUP: &str = "This file is not a Pleochroma backup.";

/// Reads the backup file `file`, after it has looked like one: not larger than a backup can be
/// (judged by its size, before a byte is read), and a header with the magic and a key-derivation
/// cost within bounds. The owner who picks the wrong file with the filter off gets a plain
/// answer, not a read of gigabytes.
fn read_backup_file(file: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let read_error = |e: std::io::Error| format!("Could not read the backup file: {e}");
    let mut input = std::fs::File::open(file).map_err(read_error)?;
    let len = input.metadata().map_err(read_error)?.len();
    if len > MAX_BACKUP_BYTES || len < u64::try_from(HEADER_LEN + 16).unwrap_or(u64::MAX) {
        return Err(NOT_A_BACKUP.to_owned());
    }
    let mut blob = Vec::with_capacity(usize::try_from(len).map_err(|_| NOT_A_BACKUP.to_owned())?);
    let mut header = [0_u8; HEADER_LEN];
    input.read_exact(&mut header).map_err(read_error)?;
    header_kdf(&header)?;
    blob.extend_from_slice(&header);
    input
        .take(MAX_BACKUP_BYTES)
        .read_to_end(&mut blob)
        .map_err(read_error)?;
    Ok(blob)
}

/// The key-derivation cost in a backup header, after the magic and the bounds are checked.
fn header_kdf(header: &[u8]) -> Result<Kdf, String> {
    if header.len() < HEADER_LEN || &header[..8] != MAGIC {
        return Err(NOT_A_BACKUP.to_owned());
    }
    let word = |at: usize| {
        u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    Kdf {
        memory_kib: word(8),
        passes: word(12),
        lanes: word(16),
    }
    .check()
}

/// Puts the certificate files of `entries` in `<data_dir>/pki`, all or nothing: they are written
/// to `pki.restore-tmp` first, the current `pki` is moved to `pki.before-restore-<stamp>`, and
/// the new folder is renamed into place. A failure at any step leaves the current certificates
/// where they were. Returns the folder the old certificates were moved to, if there were any.
fn swap_in_certificates(
    data_dir: &Path,
    entries: &[Entry],
    stamp: &str,
) -> Result<Option<PathBuf>, String> {
    let pki_dir = data_dir.join("pki");
    let staging = data_dir.join("pki.restore-tmp");
    // A leftover of an earlier failed restore.
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)
        .map_err(|e| format!("Could not create the certificate folder: {e}"))?;
    for entry in entries {
        if let Some(name) = entry.name.strip_prefix(PKI_PREFIX)
            && let Err(e) = write_private(&staging.join(name), &entry.data)
        {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }
    }
    let aside = pki_dir
        .exists()
        .then(|| data_dir.join(format!("pki.before-restore-{stamp}")));
    if let Some(aside) = &aside
        && let Err(e) = std::fs::rename(&pki_dir, aside)
    {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!(
            "Could not set the current certificates aside: {e}. Nothing was changed."
        ));
    }
    if let Err(e) = std::fs::rename(&staging, &pki_dir) {
        let put_back = aside
            .as_ref()
            .is_none_or(|aside| std::fs::rename(aside, &pki_dir).is_ok());
        let _ = std::fs::remove_dir_all(&staging);
        return Err(if let (Some(aside), false) = (&aside, put_back) {
            format!(
                "Could not put the restored certificates in place: {e}. The current certificates are in {}.",
                aside.display()
            )
        } else {
            format!(
                "Could not put the restored certificates in place: {e}. The current certificates were kept."
            )
        });
    }
    Ok(aside)
}

/// Reads the files a backup holds: the settings file and the flat files of `pki/`.
fn collect(settings_file: &Path, data_dir: &Path) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    if settings_file.is_file() {
        entries.push(Entry {
            name: SETTINGS_ENTRY.to_owned(),
            data: read_small(settings_file)?,
        });
    }
    let pki_dir = data_dir.join("pki");
    let read = std::fs::read_dir(&pki_dir)
        .map_err(|_| "There are no certificates to back up in the data folder.".to_owned())?;
    for item in read.flatten() {
        let path = item.path();
        let Some(name) = item.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !path.is_file() || !safe_file_name(&name) {
            continue;
        }
        entries.push(Entry {
            name: format!("{PKI_PREFIX}{name}"),
            data: read_small(&path)?,
        });
    }
    let has_ca = entries
        .iter()
        .any(|e| e.name == format!("{PKI_PREFIX}{}", crate::pki::CA_CERT_FILE));
    if !has_ca {
        return Err("There are no certificates to back up in the data folder.".to_owned());
    }
    if entries.len() > MAX_FILES {
        return Err("The certificate folder holds too many files for a backup.".to_owned());
    }
    Ok(entries)
}

/// Reads a file of at most [`MAX_FILE_BYTES`].
fn read_small(path: &Path) -> Result<Zeroizing<Vec<u8>>, String> {
    let meta =
        std::fs::metadata(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{} is too large for a backup.", path.display()));
    }
    std::fs::read(path)
        .map(Zeroizing::new)
        .map_err(|e| format!("Could not read {}: {e}", path.display()))
}

/// A file name that stays inside the certificate folder: no separators, no `..`, not empty.
fn safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':', '\0'])
}

/// Whether a certificate-folder file holds a secret: a private key or the operator secret.
fn is_secret_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    Path::new(&lower)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("key"))
        || lower.contains("secret")
}

/// Writes a certificate-folder file through the shared atomic writers
/// ([`crate::blocks::atomic_write`]: synced, renamed, folder synced). A secret (a private key,
/// the operator secret) is created readable by its owner only where the system has such a
/// notion, never with default permissions first: a key goes through `write_private_key_atomic`,
/// and on Unix any other (binary) secret is created with mode 0600. That last case is the one
/// write that is not atomic: the file sits in the staging folder that is swapped in whole.
fn write_private(path: &Path, data: &[u8]) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| format!("Could not write {}: {e}", path.display());
    let secret = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(is_secret_file);
    if !secret {
        return crate::blocks::atomic_write::write_atomic(path, data).map_err(|e| fail(&e));
    }
    if let Ok(text) = std::str::from_utf8(data) {
        return crate::blocks::atomic_write::write_private_key_atomic(path, text);
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|e| fail(&e))?;
    std::io::Write::write_all(&mut file, data).map_err(|e| fail(&e))
}

/// The key for `password`, derived with Argon2id.
fn derive_key(password: &str, salt: &[u8], kdf: Kdf) -> Result<Zeroizing<[u8; 32]>, String> {
    let params =
        Params::new(kdf.memory_kib, kdf.passes, kdf.lanes, Some(32)).map_err(|_| damaged())?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0_u8; 32]);
    argon
        .hash_password_into(password.as_bytes(), salt, &mut key[..])
        .map_err(|_| "Could not derive the key from the password.".to_owned())?;
    Ok(key)
}

/// Seals `plain` with `password`: the header, then the AES-256-GCM ciphertext.
fn seal(plain: &[u8], password: &str, kdf: Kdf) -> Result<Vec<u8>, String> {
    let kdf = kdf.check()?;
    let rng = SystemRandom::new();
    let mut salt = [0_u8; SALT_LEN];
    let mut nonce = [0_u8; NONCE_LEN];
    rng.fill(&mut salt)
        .and_then(|()| rng.fill(&mut nonce))
        .map_err(|_| "Could not get random bytes for the backup.".to_owned())?;

    let mut out = Vec::with_capacity(HEADER_LEN + plain.len() + 16);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&kdf.memory_kib.to_le_bytes());
    out.extend_from_slice(&kdf.passes.to_le_bytes());
    out.extend_from_slice(&kdf.lanes.to_le_bytes());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);

    let key = derive_key(password, &salt, kdf)?;
    let cipher = Aes256Gcm::new_from_slice(&key[..])
        .map_err(|_| "Could not start the encryption.".to_owned())?;
    let nonce: Nonce<Aes256Gcm> = nonce.into();
    let sealed = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plain,
                aad: &out,
            },
        )
        .map_err(|_| "Could not encrypt the backup.".to_owned())?;
    out.extend_from_slice(&sealed);
    Ok(out)
}

/// Opens what [`seal`] made.
fn open(blob: &[u8], password: &str) -> Result<Vec<u8>, String> {
    if blob.len() < HEADER_LEN + 16 {
        return Err(NOT_A_BACKUP.to_owned());
    }
    let kdf = header_kdf(blob)?;
    let salt = &blob[20..20 + SALT_LEN];
    let nonce = &blob[20 + SALT_LEN..HEADER_LEN];
    let key = derive_key(password, salt, kdf)?;
    let cipher = Aes256Gcm::new_from_slice(&key[..])
        .map_err(|_| "Could not start the decryption.".to_owned())?;
    let nonce: Nonce<Aes256Gcm> = Nonce::<Aes256Gcm>::try_from(nonce)
        .map_err(|_| "This file is not a Pleochroma backup.".to_owned())?;
    cipher
        .decrypt(
            &nonce,
            Payload {
                msg: &blob[HEADER_LEN..],
                aad: &blob[..HEADER_LEN],
            },
        )
        .map_err(|_| "The password is wrong, or the backup file is damaged.".to_owned())
}

#[cfg(test)]
mod hardening_tests;

#[cfg(test)]
mod tests;
