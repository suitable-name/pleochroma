//! Tests for the mirror sync pipeline, built against [`crate::testing::FakeTransport`], a
//! scripted, in-memory [`LibraryTransport`](crate::LibraryTransport).

mod attachments;
mod caches;
mod design_file_storage;
mod frosting;
mod incomplete;
mod local_designs;
mod lost_connection;
mod out_of_step;
mod passes;
mod record;
mod revision;
mod saved_fields;
mod shared_lock;
mod surface_finish;
mod written;
