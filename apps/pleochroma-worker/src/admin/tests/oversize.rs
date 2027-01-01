//! A push that does not fit one frame never costs the session its connection.

use super::Fixture;
use crate::admin::{SessionIo, session::send_through};
use pleochroma_net::{
    admin::{
        protocol::{AdminPush, AdminReply},
        status::{CoordinatorState, CoordinatorStatus, DeviceStatus, LogLevel, LogLine},
    },
    messages::{PeerRole, read_control_message},
};
use std::{
    io::{self, Cursor, Read, Write},
    time::Duration,
};

/// A stream that keeps what is written to it.
#[derive(Default)]
struct Sink(Vec<u8>);

impl Read for Sink {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl SessionIo for Sink {
    fn set_read_timeout(&mut self, _timeout: Option<Duration>) -> io::Result<()> {
        Ok(())
    }

    fn set_write_timeout(&mut self, _timeout: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

/// A status whose encoding is well over the 1 MiB control frame.
fn huge_status() -> CoordinatorStatus {
    let mut status = CoordinatorStatus::minimal("Studio", "0.12.0", 49, CoordinatorState::Running);
    status.devices = (0..30_000)
        .map(|i| DeviceStatus::new(format!("Device {i}"), format!("{i:064x}"), PeerRole::Viewer))
        .collect();
    status
}

fn pushes(sink: Sink) -> Vec<AdminPush> {
    let mut reader = Cursor::new(sink.0);
    let mut out = Vec::new();
    while let Ok(push) = read_control_message::<_, AdminPush>(&mut reader) {
        out.push(push);
    }
    out
}

#[test]
fn an_oversized_status_is_sent_with_its_lists_cut_and_a_warning() {
    let fx = Fixture::start(false, false);
    let status = huge_status();

    // A pushed status.
    let mut sink = Sink::default();
    send_through(
        &mut sink,
        fx.handle.core(),
        &AdminPush::Status(Box::new(status.clone())),
    )
    .expect("an oversized status does not end the session");
    let sent = pushes(sink);
    let [AdminPush::Status(cut)] = sent.as_slice() else {
        panic!("one reduced status expected, got {sent:?}");
    };
    assert!(!cut.devices.is_empty() && cut.devices.len() < status.devices.len());
    assert!(
        cut.warnings.iter().any(|w| w.contains("cut")),
        "{:?}",
        cut.warnings
    );

    // The answer to a `Status` request.
    let mut sink = Sink::default();
    send_through(
        &mut sink,
        fx.handle.core(),
        &AdminPush::ok(7, AdminReply::Status(Box::new(status))),
    )
    .expect("an oversized answer does not end the session");
    let sent = pushes(sink);
    assert!(
        matches!(
            sent.as_slice(),
            [AdminPush::Response { req_id: 7, result: Ok(AdminReply::Status(cut)) }]
                if !cut.devices.is_empty()
        ),
        "{sent:?}"
    );
}

#[test]
fn an_oversized_log_line_is_left_out_and_an_oversized_answer_becomes_an_error() {
    let fx = Fixture::start(false, false);
    let line = LogLine {
        run: 1,
        seq: 1,
        time: 1,
        level: LogLevel::Info,
        target: "t".to_owned(),
        message: "x".repeat(2 * 1024 * 1024),
    };
    let mut sink = Sink::default();
    send_through(&mut sink, fx.handle.core(), &AdminPush::Log(line))
        .expect("an oversized log line does not end the session");
    assert!(sink.0.is_empty(), "nothing is written for it");

    let mut sink = Sink::default();
    let chunk = AdminReply::ResultChunk {
        job: pleochroma_net::admin::status::JobId([1; 16]),
        index: 0,
        total_len: 1,
        data: vec![0; 2 * 1024 * 1024],
        last: true,
    };
    send_through(&mut sink, fx.handle.core(), &AdminPush::ok(9, chunk))
        .expect("an oversized answer does not end the session");
    let sent = pushes(sink);
    assert!(
        matches!(
            sent.as_slice(),
            [AdminPush::Response {
                req_id: 9,
                result: Err(_)
            }]
        ),
        "{sent:?}"
    );
}
