//! Runs the checked-in output of `tokimori::generate` with the default features.
//!
//! The reviewed mappings are in `tests/support/generate.rs`. Never edit the `*_spec.rs` files.
//! `tests/generate.rs` compares them with new output.

mod outbox;
mod outbox_spec;
mod worker;
mod worker_spec;
mod xiryu_spec;
