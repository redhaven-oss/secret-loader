use std::fmt::{self, Debug, Formatter};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::error::Error;
use crate::values::Values;
use crate::vault::{self, Source};

const LIMIT: Duration = Duration::from_secs(30);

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
    /// It blocks until the provider answers, for 30 seconds at most. [`Manifest::load_within`] takes
    /// another limit. SecretSpec makes and stores a value for a secret that
    /// has `generate` and no value.
    ///
    /// # Errors
    ///
    /// Fails when a required secret has no value, when the manifest gives a secret `as_path`, when a value isn't
    /// UTF-8 text, when SecretSpec can't read the manifest or a provider, and when the time is up. The
    /// error names each secret that is wrong, and the load gives no value.
    pub fn load(&self) -> Result<Values, Error> {
        self.load_within(LIMIT)
    }

    /// [`Manifest::load`] with a time limit of its own.
    ///
    /// Use it for a slow vault, or for a provider that waits for a person, such as a password manager
    /// that asks for a fingerprint.
    ///
    /// Nothing can stop SecretSpec. When the time is up, its thread goes on until it gives up or the
    /// process exits. So exit on the error, as `main` does when it returns it.
    ///
    /// ```no_run
    /// use std::time::Duration;
    ///
    /// use redhaven_secret_loader::Manifest;
    ///
    /// # const SECRETS: &str = "";
    /// let values = Manifest::embedded(SECRETS).load_within(Duration::from_secs(120))?;
    /// # Ok::<(), redhaven_secret_loader::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Fails when [`Manifest::load`] does.
    pub fn load_within(&self, limit: Duration) -> Result<Values, Error> {
        vault::load(self.source(), limit)
    }

    pub(crate) fn source(&self) -> Arc<Source> {
        Arc::clone(&self.0)
    }
}
