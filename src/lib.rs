//! Loads an application's secrets from any vault into Laravel for Rust.
//!
//! [SecretSpec](https://secretspec.dev), by Cachix, talks to the vault. This crate gives what it
//! finds to the application.
//!
//! - [`Manifest::load`] reads each secret at startup, for `ApplicationBuilder::with_envs`. It gives
//!   all of the [`Values`], or an [`Error`] that names each missing secret.
//! - [`Manifest::password`] reads a database password each time a connection opens.
//!
//! ```no_run
//! use std::process::ExitCode;
//!
//! use laravel::Application;
//! use redhaven_secret_loader::{Error, Manifest};
//!
//! # const SECRETS: &str = "";
//! fn main() -> Result<ExitCode, Error> {
//!     let manifest = Manifest::embedded(SECRETS);
//!     let values = manifest.load()?;
//!     let password = manifest.password("DB_PASSWORD")?;
//!
//!     Ok(Application::configure()
//!         .with_envs(values)
//!         .with_config(move |config, _| {
//!             let name = config.database.default.clone();
//!             if let Some(connection) = config.database.connections.remove(&name) {
//!                 let connection = connection.password_provider(password);
//!                 config.database.add_connection(name, connection);
//!             }
//!         })
//!         .run())
//! }
//! ```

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

mod error;
mod manifest;
mod password;
mod values;
mod vault;

pub use error::Error;
pub use manifest::Manifest;
pub use values::Values;
