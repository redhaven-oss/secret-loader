//! Loads an application's secrets from any vault into Laravel for Rust.
//!
//! [SecretSpec](https://secretspec.dev) talks to the vault. This crate gives what it finds to the
//! application.

#![warn(
    missing_docs,
    unreachable_pub,
    clippy::allow_attributes,
    clippy::dbg_macro,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::let_underscore_must_use,
    clippy::panic,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::todo,
    clippy::unimplemented,
    clippy::unwrap_used
)]
