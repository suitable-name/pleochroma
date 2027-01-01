//! The pipe that carries the pictures to the encoder, with this test program as the encoder.

use std::{io::Read as _, process::Stdio};

use super::*;
use crate::gui::child_process::console_command;

const MODE: &str = "PLEOCHROMA_STAND_IN";
const COPY: &str = "PLEOCHROMA_STAND_IN_FILE";
const FRAMES: &str = "PLEOCHROMA_STAND_IN_FRAMES";

/// This test program as an encoder in `mode`, with its status going into `status`.
pub(super) fn stand_in(mode: &str, copy: &Path, frames: usize, status: &Path) -> Command {
    // `module_path!()` begins with the crate's name, the name of a test does not.
    let (_, module) = module_path!().split_once("::").unwrap();
    let mut command = console_command(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            &format!("{module}::stand_in_encoder"),
            "--nocapture",
        ])
        .env(MODE, mode)
        .env(COPY, copy)
        .env(FRAMES, frames.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::from(File::create(status).unwrap()));
    command
}

/// What the encoder does in the program that [`stand_in`] starts; nothing in a test run.
#[test]
fn stand_in_encoder() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    let say = |text: &str| std::io::stderr().write_all(text.as_bytes()).unwrap();
    match mode.as_str() {
        // Never reads, so the pipe fills up.
        "stay" => {
            say("frame=1\n");
            loop {
                std::thread::park();
            }
        }
        "fail" => {
            say("Unknown encoder 'libx264'\n");
            std::process::exit(1);
        }
        _ => {
            let mut bytes = Vec::new();
            std::io::stdin().read_to_end(&mut bytes).unwrap();
            std::fs::write(std::env::var_os(COPY).unwrap(), bytes).unwrap();
            let frames = std::env::var(FRAMES).unwrap();
            let end = if mode == "open" { "" } else { "progress=end\n" };
            say(&format!("frame={frames}\n{end}"));
        }
    }
}

#[test]
fn the_encoder_gets_every_picture_in_order_and_then_the_end_of_its_input() {
    let dir = encode_dir();
    let paths = png_frames(&dir);
    let repeated = vec![
        paths[0].clone(),
        paths[1].clone(),
        paths[1].clone(),
        paths[2].clone(),
    ];
    for pictures in [paths, repeated] {
        let copy = dir.join("copy");
        let status = dir.join("status");
        let command = stand_in("read", &copy, pictures.len(), &status);
        let mut shares = Vec::new();
        let result = run_encoder(
            command,
            &pictures,
            &status,
            &AtomicBool::new(false),
            &mut |share| shares.push(share),
        );
        assert_eq!(result, Ok(()));
        let joined: Vec<u8> = pictures
            .iter()
            .flat_map(|path| std::fs::read(path).unwrap())
            .collect();
        assert_eq!(std::fs::read(&copy).unwrap(), joined);
        assert_eq!(shares.last(), Some(&1.0));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_cancel_ends_an_encoder_that_does_not_read() {
    let dir = encode_dir();
    let big = dir.join("big.png");
    std::fs::write(&big, vec![0_u8; 1 << 20]).unwrap();
    let status = dir.join("status");
    let command = stand_in("stay", &dir.join("copy"), 1, &status);
    let cancel = AtomicBool::new(false);
    let result = run_encoder(command, &[big], &status, &cancel, &mut |_| {
        cancel.store(true, Ordering::Relaxed);
    });
    assert_eq!(result, Err("Video encoding was cancelled".to_owned()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_encoder_that_ends_badly_is_named() {
    let dir = encode_dir();
    let paths = png_frames(&dir);
    let status = dir.join("status");
    let run = |command: Command| {
        run_encoder(
            command,
            &paths,
            &status,
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .unwrap_err()
    };

    let failed = run(stand_in("fail", &dir.join("copy"), 3, &status));
    assert!(failed.starts_with("ffmpeg exited with status"), "{failed}");
    assert!(
        failed.ends_with(" -- Unknown encoder 'libx264'"),
        "{failed}"
    );
    for (mode, frames) in [("short", 2), ("open", 3)] {
        let error = run(stand_in(mode, &dir.join("copy"), frames, &status));
        assert_eq!(error, "ffmpeg did not encode all 3 frames", "{mode}");
    }
    let missing = run(Command::new("pleochroma-no-such-program"));
    assert!(missing.starts_with("Failed to launch ffmpeg: "), "{missing}");
    std::fs::remove_dir_all(&dir).unwrap();
}
