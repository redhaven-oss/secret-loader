use std::fmt::{self, Debug, Display, Formatter};
use std::time::Duration;

/// Why a load or a password read gave no value.
///
/// It names each secret that is wrong, and never holds a value. Its `Debug` is its `Display` text,
/// because Rust prints the `Debug` of an error that `main` returns.
#[derive(Clone, PartialEq, Eq)]
pub struct Error(Box<Problem>);

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Problem {
    Load(Unloaded),
    Cached { secret: String, route: String },
    Undeclared { secret: String },
    NoPassword { secret: String },
    PasswordNotText { secret: String },
    Feature { provider: String, feature: String },
    SecretSpec { kind: &'static str },
    Late { limit: Duration },
    Stopped,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Unloaded {
    pub(crate) provider: String,
    pub(crate) profile: String,
    pub(crate) missing: Vec<String>,
    pub(crate) unmet: Vec<String>,
    pub(crate) files: Vec<String>,
    pub(crate) not_text: Vec<String>,
}

impl From<Problem> for Error {
    fn from(problem: Problem) -> Self {
        Self(Box::new(problem))
    }
}

impl std::error::Error for Error {}

impl Debug for Error {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        Display::fmt(self, f)
    }
}

impl Display for Error {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match &*self.0 {
            Problem::Load(unloaded) => Display::fmt(unloaded, f),
            Problem::Cached { secret, route } => write!(
                f,
                "The password `{secret}` would come from a cache of SecretSpec, through {route}, so \
                 it could be older than the vault's. Use a provider alias without a `cache` there"
            ),
            Problem::Undeclared { secret } => write!(
                f,
                "The manifest declares no secret `{secret}` in the active profile and scope. \
                 Declare it in `secretspec.toml`"
            ),
            Problem::NoPassword { secret } => write!(
                f,
                "The vault has no value for the password `{secret}`. Set it in the vault"
            ),
            Problem::PasswordNotText { secret } => {
                write!(f, "The value of the password `{secret}` isn't UTF-8 text")
            }
            Problem::Feature { provider, feature } => write!(
                f,
                "The provider `{provider}` needs the feature `{feature}` of `redhaven-secret-loader`. \
                 Add it in `Cargo.toml`"
            ),
            Problem::SecretSpec { kind } => write!(
                f,
                "SecretSpec couldn't read the secrets: `{kind}`. Its own text can hold a value, so it \
                 isn't here. Run `secretspec check` on the same manifest to see it"
            ),
            Problem::Late { limit } => write!(
                f,
                "The provider didn't give the secrets within {limit:?}. Check that the vault answers, \
                 or give the load more time with `Manifest::load_within`"
            ),
            Problem::Stopped => write!(f, "The thread that read the vault stopped"),
        }
    }
}

impl Display for Unloaded {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The secrets of the profile `{}`, with the provider `{}`, didn't load",
            self.profile, self.provider
        )?;
        for (names, what) in [
            (&self.missing, "Required, with no value"),
            (&self.files, "With `as_path`, which this crate refuses"),
            (&self.not_text, "With a value that isn't UTF-8 text"),
        ] {
            if !names.is_empty() {
                write!(f, ". {what}: `{}`", names.join("`, `"))?;
            }
        }
        for unmet in &self.unmet {
            write!(f, ". {unmet}")?;
        }
        Ok(())
    }
}
