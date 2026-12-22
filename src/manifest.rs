use std::fmt::{self, Debug, Formatter};
use std::path::PathBuf;
use std::sync::Arc;

use crate::error::Error;
use crate::values::Values;
use crate::vault::{self, Source};

/// The `secretspec.toml` that declares an application's secrets.
///
/// It reads nothing until a load. Call it from the application's `main`, never from its
/// `configure()`: the tests call `configure()`, and each one would contact the vault.
///
/// SecretSpec chooses the provider and the profile. `SECRETSPEC_PROVIDER` and `SECRETSPEC_PROFILE`
/// override them. Set these in the process environment, not in `.env`: the framework reads `.env`
/// after the load.
///
/// Its `Debug` shows none of its text, which can hold a default value.
#[derive(Clone)]
pub struct Manifest(Arc<Source>);

impl Debug for Manifest {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("Manifest").finish_non_exhaustive()
    }
}

impl Manifest {
    /// A manifest from its text, such as `include_str!("../secretspec.toml")`.
    ///
    /// The binary holds the text, so it starts from any folder. SecretSpec refuses a text with
    /// `extends`. Use [`Manifest::file`] for one. A relative path of a provider starts from the
    /// folder where the application starts.
    pub fn embedded(text: impl Into<String>) -> Self {
        Self(Arc::new(Source::Text(text.into())))
    }

    /// A manifest from its file, which each load reads again.
    ///
    /// A relative path of a provider starts from the folder of the file.
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self(Arc::new(Source::File(path.into())))
    }

    /// Reads each secret of the active profile. Give the values to
    /// `ApplicationBuilder::with_envs`.
    ///
    /// A value replaces a variable of the same name. No value goes in the process environment, so
    /// no child process inherits one.
    ///
    /// It blocks until the provider answers. SecretSpec makes and stores a value for a secret that
    /// has `generate` and no value.
    ///
    /// # Errors
    ///
    /// Fails when a required secret has no value, when the manifest gives a secret `as_path`, when a value isn't
    /// UTF-8 text, and when SecretSpec can't read the manifest or a provider. The error names each
    /// such secret, and the load gives no value.
    pub fn load(&self) -> Result<Values, Error> {
        vault::load(&self.0)
    }

    pub(crate) fn source(&self) -> Arc<Source> {
        Arc::clone(&self.0)
    }
}
