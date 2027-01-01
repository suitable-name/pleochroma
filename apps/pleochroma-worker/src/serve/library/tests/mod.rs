//! Tests for `serve::library`: [`design`] covers single-record lookups
//! (`FetchDesign`/`FetchAttachment`/`FetchDesignSource`/`FilterOptions`), [`search`]
//! covers the multi-row `Search`/`SearchPage` protocol and the pure
//! `sort_order_from_wire` mapping, [`handle`] covers `LibraryHandle`'s lazy open.
//! [`source`] covers what `FetchDesignSource` makes of each kind of design file (and the error
//! replies of the library).
//! [`attachment`] covers what `FetchAttachment` serves for a stored design file.
//! [`replies`] covers what the replies are built from and how much they hold.
//! [`damaged`] covers the replies of a library with rows that do not decode.
//! [`fixtures`] holds the shared populated-database builder the topic files seed their
//! assertions against.

mod attachment;
mod damaged;
mod design;
mod fixtures;
mod handle;
mod replies;
mod search;
mod source;
