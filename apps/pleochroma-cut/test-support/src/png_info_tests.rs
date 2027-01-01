//! Runs the PNG decoder of the screenshot driver (`scripts/png_info.ps1`) on hand-built files.

use crate::{pwsh, test_root::TestRoot};
use std::{fs, path::Path, process::Command};

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut low, mut high) = (1_u32, 0_u32);
    for &byte in bytes {
        low = (low + u32::from(byte)) % 65_521;
        high = (high + low) % 65_521;
    }
    (high << 16) | low
}

fn chunk(kind: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
    out
}

/// An 8-bit RGB, non-interlaced PNG of `width` x `height` whose pixel stream is `raw` (stored
/// deflate blocks inside a zlib wrapper).
fn png(width: u32, height: u32, raw: &[u8]) -> Vec<u8> {
    let mut header = width.to_be_bytes().to_vec();
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    let length = u16::try_from(raw.len()).unwrap();
    let mut zlib = vec![0x78, 0x01, 0x01];
    zlib.extend_from_slice(&length.to_le_bytes());
    zlib.extend_from_slice(&(!length).to_le_bytes());
    zlib.extend_from_slice(raw);
    zlib.extend_from_slice(&adler32(raw).to_be_bytes());
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    out.extend(chunk(*b"IHDR", &header));
    out.extend(chunk(*b"IDAT", &zlib));
    out.extend(chunk(*b"IEND", &[]));
    out
}

/// What `png_info.ps1 -CheckPng <bytes>` says: whether pwsh accepted the file, and its line.
fn check(pwsh: &Path, script: &Path, folder: &Path, name: &str, bytes: &[u8]) -> (bool, String) {
    let file = folder.join(name);
    fs::write(&file, bytes).unwrap();
    let output = Command::new(pwsh)
        .args(["-NoProfile", "-File"])
        .arg(script)
        .arg("-CheckPng")
        .arg(&file)
        .output()
        .expect("the probed pwsh starts");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).trim().to_owned(),
    )
}

/// `Read-PngInfo` accepts a decodable picture and refuses broken files.
///
/// Broken is a file cut before IEND, pixel data of the wrong size or a garbage header. No `pwsh`
/// on PATH is a reported skip, or a failure when `PLEOCHROMA_REQUIRE_PWSH` is set (the
/// counterpart of `PLEOCHROMA_REQUIRE_PYTHON` for the Python half of the screenshot workspace).
#[test]
fn the_png_decoder_accepts_a_picture_and_refuses_broken_files() {
    let Some(pwsh) = pwsh::pwsh() else {
        return;
    };
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("scripts")
        .join("png_info.ps1");
    let root = TestRoot::new();
    let folder = root.path();

    let valid = png(2, 1, &[0, 10, 20, 30, 40, 50, 60]);
    let (ok, line) = check(&pwsh, &script, folder, "valid.png", &valid);
    assert!(ok && line == "True|2x1|", "{line}");

    let truncated = &valid[..valid.len() - 12];
    let (ok, line) = check(&pwsh, &script, folder, "truncated.png", truncated);
    assert!(!ok && line.contains("IEND"), "{line}");

    // The header promises 7 bytes of pixels; the stream inflates to 5.
    let short = png(2, 1, &[0, 1, 2, 3, 4]);
    let (ok, line) = check(&pwsh, &script, folder, "short.png", &short);
    assert!(!ok && line.contains("header needs 7"), "{line}");

    let (ok, line) = check(&pwsh, &script, folder, "garbage.png", &[0xAB; 80]);
    assert!(!ok && line.contains("no PNG signature"), "{line}");
}
