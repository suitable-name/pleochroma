//! How an import reads a file: never past the limit of its kind, and in pieces where only a
//! digest is wanted, so that a large file is refused before it costs memory.

use super::plan::ContentDigest;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

/// How much of a file [`digest_file`] keeps for telling what it is.
pub(super) const HEAD_BYTES: usize = 64 * 1024;

/// The size of the pieces a file is read in.
const CHUNK_BYTES: usize = 64 * 1024;

#[cfg(test)]
thread_local! {
    /// How often a file was opened for reading, on this thread.
    pub(super) static OPENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How often the read loop asked for a piece, on this thread.
    static CHUNKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Why a file was not read.
#[derive(Debug)]
pub(super) enum Refused {
    /// It is longer than the limit: its stated length, or what had come when reading stopped.
    TooLarge { bytes: u64 },
    /// It cannot be opened or read.
    Io(io::Error),
}

/// What the plan needs of a file.
#[derive(Debug)]
pub(super) struct FileDigest {
    /// The digest of the whole file.
    pub(super) content: ContentDigest,
    /// Its first [`HEAD_BYTES`] bytes.
    pub(super) head: Vec<u8>,
}

/// The digest and head of the file at `path`, without holding it in memory.
///
/// # Errors
///
/// [`Refused::TooLarge`] when it is longer than `limit`, else [`Refused::Io`].
pub(super) fn digest_file(path: &Path, limit: u64) -> Result<FileDigest, Refused> {
    let (file, _) = open_within(path, limit)?;
    digest_from(file, limit)
}

/// The bytes of the file at `path`.
///
/// # Errors
///
/// [`Refused::TooLarge`] when it is longer than `limit`, else [`Refused::Io`].
pub(super) fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>, Refused> {
    let (file, stated) = open_within(path, limit)?;
    read_from(file, stated, limit)
}

/// The size for a sentence, in whole MiB, rounded up.
#[must_use]
pub(super) fn size_text(bytes: u64) -> String {
    format!("{} MiB", bytes.div_ceil(1024 * 1024))
}

/// Opens `path` and refuses a length over `limit` before anything is read.
fn open_within(path: &Path, limit: u64) -> Result<(File, u64), Refused> {
    #[cfg(test)]
    OPENED.with(|opened| opened.set(opened.get() + 1));
    let file = File::open(path).map_err(Refused::Io)?;
    let stated = file.metadata().map_err(Refused::Io)?.len();
    if stated > limit {
        return Err(Refused::TooLarge { bytes: stated });
    }
    Ok((file, stated))
}

/// Digests what `reader` gives, at most `limit` bytes.
fn digest_from(reader: impl Read, limit: u64) -> Result<FileDigest, Refused> {
    let mut hasher = Sha256::new();
    let mut head = Vec::new();
    read_chunks(reader, limit, |chunk| {
        hasher.update(chunk);
        let wanted = HEAD_BYTES - head.len();
        head.extend_from_slice(&chunk[..chunk.len().min(wanted)]);
    })?;
    Ok(FileDigest {
        content: hasher.finalize().into(),
        head,
    })
}

/// Collects what `reader` gives, at most `limit` bytes; `stated` is the length expected.
fn read_from(reader: impl Read, stated: u64, limit: u64) -> Result<Vec<u8>, Refused> {
    let mut bytes = Vec::with_capacity(usize::try_from(stated.min(limit)).unwrap_or(0));
    read_chunks(reader, limit, |chunk| bytes.extend_from_slice(chunk))?;
    Ok(bytes)
}

/// Hands each piece of `reader` to `take`. A length can be wrong for a file that grows or a
/// device, so one byte past `limit` is asked for, and more than `limit` is refused.
fn read_chunks(
    reader: impl Read,
    limit: u64,
    mut take: impl FnMut(&[u8]),
) -> Result<(), Refused> {
    let mut reader = reader.take(limit.saturating_add(1));
    let mut buffer = vec![0_u8; CHUNK_BYTES];
    let mut total = 0_u64;
    loop {
        #[cfg(test)]
        CHUNKS.with(|chunks| chunks.set(chunks.get() + 1));
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(Refused::Io(error)),
        };
        total = total.saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
        take(&buffer[..count]);
    }
    if total > limit {
        return Err(Refused::TooLarge { bytes: total });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        super::plan::digest, CHUNKS, Refused, digest_file, digest_from, read_from, read_limited,
        size_text,
    };
    use crate::gui::library::local::helpers::test_support::temp_dir_for_test;
    use std::{
        fs::File,
        io::{self, Read},
    };

    /// A reader whose first piece comes and whose second fails.
    struct FailsSecond {
        calls: u8,
    }

    impl Read for FailsSecond {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.calls += 1;
            if self.calls > 1 {
                return Err(io::Error::other("gone"));
            }
            let count = buffer.len().min(10);
            buffer[..count].fill(7);
            Ok(count)
        }
    }

    #[test]
    fn a_file_over_the_limit_is_refused_before_it_is_read() {
        let dir = temp_dir_for_test("file_over_limit");
        let file = |name: &str, length: u64| {
            let path = dir.join(name);
            File::create(&path)
                .expect("create")
                .set_len(length)
                .expect("set the length");
            path
        };
        for length in [999_u64, 1_000, 0] {
            let path = file(&format!("{length}.asc"), length);
            let read = read_limited(&path, 1_000).expect("read");
            assert_eq!(read.len() as u64, length);
            let digested = digest_file(&path, 1_000).expect("digested");
            assert_eq!(digested.head.len() as u64, length);
        }

        let large = file("1001.asc", 1_001);
        CHUNKS.set(0);
        assert!(matches!(
            digest_file(&large, 1_000),
            Err(Refused::TooLarge { bytes: 1_001 })
        ));
        assert!(matches!(
            read_limited(&large, 1_000),
            Err(Refused::TooLarge { bytes: 1_001 })
        ));
        assert_eq!(CHUNKS.get(), 0);

        let missing = dir.join("missing.asc");
        for refused in [
            digest_file(&missing, 1_000).err(),
            read_limited(&missing, 1_000).err(),
        ] {
            assert!(
                matches!(&refused, Some(Refused::Io(e)) if e.kind() == io::ErrorKind::NotFound),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn a_file_that_grows_while_it_is_read_is_refused_too() {
        let digested = digest_from(io::repeat(7).take(1_001), 1_000).err();
        let read = read_from(io::repeat(7).take(1_001), 10, 1_000).err();
        for refused in [digested, read] {
            assert!(
                matches!(refused, Some(Refused::TooLarge { bytes: 1_001 })),
                "{refused:?}"
            );
        }

        let at_limit = read_from(io::repeat(7).take(1_000), 10, 1_000).expect("read");
        assert_eq!(at_limit.len(), 1_000);
        let at_limit = digest_from(io::repeat(7).take(1_000), 1_000).expect("digested");
        assert_eq!(at_limit.head.len(), 1_000);

        let digested = digest_from(FailsSecond { calls: 0 }, 1_000).err();
        let read = read_from(FailsSecond { calls: 0 }, 10, 1_000).err();
        for refused in [digested, read] {
            assert!(
                matches!(&refused, Some(Refused::Io(e)) if e.to_string() == "gone"),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn the_digest_in_pieces_equals_the_digest_of_the_whole() {
        let dir = temp_dir_for_test("digest_in_pieces");
        for length in [0_usize, 1, 65_535, 65_536, 65_537, 200_000] {
            let bytes: Vec<u8> = (0..length)
                .map(|i| u8::try_from(i % 251).expect("below 251"))
                .collect();
            let path = dir.join(format!("{length}.bin"));
            std::fs::write(&path, &bytes).expect("write");
            let digested = digest_file(&path, 1_000_000).expect("digested");
            assert_eq!(digested.content, digest(&bytes), "{length}");
            assert_eq!(digested.head, bytes[..length.min(65_536)], "{length}");
        }
    }

    #[test]
    fn the_size_is_said_in_whole_mebibytes() {
        const MIB: u64 = 1024 * 1024;
        for (bytes, said) in [
            (16 * MIB + 1, "17 MiB"),
            (17 * MIB, "17 MiB"),
            (412 * MIB - 1, "412 MiB"),
            (5 * 1024 * MIB, "5120 MiB"),
        ] {
            assert_eq!(size_text(bytes), said, "{bytes}");
        }
    }
}
