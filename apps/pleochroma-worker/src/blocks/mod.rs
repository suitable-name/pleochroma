//! Shared building blocks of the worker: the small pieces that several areas (the listeners, the
//! connection code, the settings and certificate writers, the window) build on.
//!
//! - [`thread_start`]: a named thread start that returns an error instead of panicking, with the
//!   start step injectable so a refused start can be produced in a test.
//! - [`accept_loop`]: the accept loop every listener uses (back-off, one log line per error kind
//!   and interval, ends only on the stop signal, a refused thread start refuses one connection).
//! - [`atomic_write`]: all-or-nothing file writes (temporary file, sync, rename, directory sync),
//!   the private-key variant, recoverable file sets and the staged swap of a whole folder.
//! - [`deadline_stream`]: one absolute deadline for a whole exchange on a socket, usable under a
//!   TLS stream.
//! - [`clock`]: the time source the blocks above read, so tests drive time by hand.
//! - [`lock`]: poison-tolerant mutex, read/write lock and condition variable operations.
//! - [`wait_until`]: the bounded wait for a port or a lock that another run still holds.

pub mod accept_loop;
pub mod atomic_write;
pub mod clock;
pub mod deadline_stream;
pub mod lock;
pub mod thread_start;
pub mod wait_until;
pub mod wake;
